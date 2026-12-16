use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::error::{AppError, AppResult};

const ENC_PREFIX: &str = "enc:v1:";

type HmacSha256 = Hmac<Sha256>;

/// Encrypts sensitive PII (National ID / Passport numbers) at rest using AES-256-GCM
/// and computes a keyed HMAC-SHA256 blind index for uniqueness checks without
/// ever storing plaintext IDs in database columns or indexes.
#[derive(Clone)]
pub struct SensitiveDataCipher {
    enc_key: [u8; 32],
    mac_key: [u8; 32],
}

impl SensitiveDataCipher {
    pub fn from_env_or_keyfile(env_hex: Option<&str>, db_path: &Path) -> AppResult<Self> {
        let enc_key = if let Some(raw) = env_hex.map(str::trim).filter(|s| !s.is_empty()) {
            let decoded = hex::decode(raw).map_err(|_| {
                AppError::internal("ID_CARD_ENCRYPTION_KEY must be 64 hex characters (32 bytes)")
            })?;
            if decoded.len() != 32 {
                return Err(AppError::internal(
                    "ID_CARD_ENCRYPTION_KEY must be exactly 32 bytes (64 hex chars)",
                ));
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(&decoded);
            key
        } else {
            let key_dir = db_path.parent().unwrap_or_else(|| Path::new("data"));
            std::fs::create_dir_all(key_dir)?;
            let key_path = key_dir.join(".id_key");
            if key_path.exists() {
                let txt = std::fs::read_to_string(&key_path)?;
                let decoded = hex::decode(txt.trim()).map_err(|_| {
                    AppError::internal("Corrupted .id_key file; expected 64 hex characters")
                })?;
                if decoded.len() != 32 {
                    return Err(AppError::internal("Invalid .id_key length"));
                }
                let mut key = [0u8; 32];
                key.copy_from_slice(&decoded);
                key
            } else {
                let mut key = [0u8; 32];
                rand::thread_rng().fill_bytes(&mut key);
                std::fs::write(&key_path, hex::encode(key))?;
                key
            }
        };

        let mut hasher = Sha256::new();
        hasher.update(enc_key);
        hasher.update(b"mun-id-card-blind-index-v1");
        let mac_digest = hasher.finalize();
        let mut mac_key = [0u8; 32];
        mac_key.copy_from_slice(&mac_digest);

        Ok(Self { enc_key, mac_key })
    }

    pub fn is_encrypted(val: &str) -> bool {
        val.starts_with(ENC_PREFIX)
    }

    pub fn encrypt(&self, plaintext: &str) -> AppResult<String> {
        let trimmed = plaintext.trim();
        if trimmed.is_empty() {
            return Ok(String::new());
        }
        let cipher = Aes256Gcm::new_from_slice(&self.enc_key)
            .map_err(|e| AppError::internal(format!("Cipher init error: {e}")))?;
        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, trimmed.as_bytes())
            .map_err(|e| AppError::internal(format!("Encryption error: {e}")))?;

        let mut combined = Vec::with_capacity(12 + ciphertext.len());
        combined.extend_from_slice(&nonce_bytes);
        combined.extend_from_slice(&ciphertext);
        Ok(format!("{ENC_PREFIX}{}", B64.encode(combined)))
    }

    pub fn decrypt(&self, stored: &str) -> AppResult<String> {
        if stored.is_empty() {
            return Ok(String::new());
        }
        let Some(encoded) = stored.strip_prefix(ENC_PREFIX) else {
            return Ok(stored.to_string());
        };
        let combined = B64
            .decode(encoded)
            .map_err(|_| AppError::internal("Invalid encrypted ID payload"))?;
        if combined.len() < 13 {
            return Err(AppError::internal("Truncated encrypted ID payload"));
        }
        let (nonce_bytes, ct) = combined.split_at(12);
        let cipher = Aes256Gcm::new_from_slice(&self.enc_key)
            .map_err(|e| AppError::internal(format!("Cipher init error: {e}")))?;
        let plaintext = cipher
            .decrypt(Nonce::from_slice(nonce_bytes), ct)
            .map_err(|_| AppError::internal("Failed to decrypt National ID (key mismatch)"))?;
        String::from_utf8(plaintext)
            .map_err(|_| AppError::internal("Decrypted National ID is not valid UTF-8"))
    }

    pub fn blind_index(&self, id_type: &str, plaintext: &str) -> String {
        let normalized = plaintext.trim().to_uppercase();
        if normalized.is_empty() {
            return String::new();
        }
        let mut mac =
            <HmacSha256 as Mac>::new_from_slice(&self.mac_key).expect("HMAC accepts any key size");
        mac.update(id_type.trim().to_lowercase().as_bytes());
        mac.update(b":");
        mac.update(normalized.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }
}

/// Sliding-window rate limiter to defend login & reset endpoints against brute-force attacks.
pub struct RateLimiter {
    window: Duration,
    max_requests: usize,
    buckets: Mutex<HashMap<String, Vec<Instant>>>,
}

impl RateLimiter {
    pub fn new(window_secs: u64, max_requests: usize) -> Self {
        Self {
            window: Duration::from_secs(window_secs),
            max_requests,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn check_and_record(&self, key: &str) -> AppResult<()> {
        let now = Instant::now();
        let mut map = self.buckets.lock().unwrap();
        let entries = map.entry(key.to_string()).or_default();
        entries.retain(|t| now.duration_since(*t) < self.window);
        if entries.len() >= self.max_requests {
            return Err(AppError::bad_request(
                "Too many requests. Please wait a few minutes before retrying (请求过于频繁，请稍后再试)",
            ));
        }
        entries.push(now);
        Ok(())
    }
}

/// Validates an 18-digit Chinese Resident Identity Card (GB 11643-1999):
/// - 17 digits + check char (0-9 or X)
/// - Valid birth date (YYYYMMDD, 1900..=current year)
/// - Weighted ISO 7064:1983 MOD 11-2 checksum verification
pub fn validate_chinese_national_id(raw: &str) -> Result<String, String> {
    let id = raw.trim().to_uppercase();
    let bytes = id.as_bytes();
    if bytes.len() != 18 {
        return Err(
            "Chinese National ID must be exactly 18 characters (中国居民身份证须为18位)".to_string(),
        );
    }
    if !bytes[..17].iter().all(|b| b.is_ascii_digit()) {
        return Err(
            "First 17 characters of Chinese National ID must be digits (身份证前17位须为数字)"
                .to_string(),
        );
    }
    let last = bytes[17];
    if !last.is_ascii_digit() && last != b'X' {
        return Err(
            "Last character of Chinese National ID must be a digit or 'X' (身份证校验位须为数字或X)"
                .to_string(),
        );
    }

    let year: i32 = id[6..10].parse().unwrap_or(0);
    let month: u32 = id[10..12].parse().unwrap_or(0);
    let day: u32 = id[12..14].parse().unwrap_or(0);
    let current_year = chrono::Utc::now()
        .format("%Y")
        .to_string()
        .parse::<i32>()
        .unwrap_or(2100);
    if year < 1900 || year > current_year {
        return Err("Invalid birth year in Chinese National ID (身份证出生年份无效)".to_string());
    }
    if chrono::NaiveDate::from_ymd_opt(year, month, day).is_none() {
        return Err("Invalid birth date in Chinese National ID (身份证出生日期无效)".to_string());
    }

    const WEIGHTS: [u32; 17] = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    const CHECK_CHARS: [u8; 11] = [b'1', b'0', b'X', b'9', b'8', b'7', b'6', b'5', b'4', b'3', b'2'];
    let sum: u32 = bytes[..17]
        .iter()
        .enumerate()
        .map(|(i, b)| ((b - b'0') as u32) * WEIGHTS[i])
        .sum();
    let expected = CHECK_CHARS[(sum % 11) as usize];
    if last != expected {
        return Err(format!(
            "Invalid Chinese National ID checksum (身份证校验码不通过，应为 '{}')",
            expected as char
        ));
    }

    Ok(id)
}

/// Validates an identity document according to `id_type` ("china_id", "passport", "other").
pub fn validate_identity_document(id_type: &str, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().to_uppercase();
    match id_type {
        "china_id" => validate_chinese_national_id(&trimmed),
        "passport" => {
            if trimmed.len() < 5
                || trimmed.len() > 20
                || !trimmed
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
            {
                return Err(
                    "Passport number must be 5-20 alphanumeric characters (护照号须为5-20位字母或数字)"
                        .to_string(),
                );
            }
            Ok(trimmed)
        }
        "other" => {
            if trimmed.len() < 4 || trimmed.len() > 32 {
                return Err(
                    "Document ID must be between 4 and 32 characters (其他证件号须为4-32位)"
                        .to_string(),
                );
            }
            Ok(trimmed)
        }
        _ => Err("Unsupported ID type; use china_id, passport, or other (不支持的证件类型)".to_string()),
    }
}

