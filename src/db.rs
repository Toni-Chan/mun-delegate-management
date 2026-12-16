use chrono::{Duration, Utc};
use rusqlite::{params, Connection};
use std::path::Path;

use crate::auth::{default_permissions_for_role, hash_password};
use crate::crypto::SensitiveDataCipher;
use crate::error::AppResult;

pub fn init_database(
    path: &Path,
    seed_demo: bool,
    cipher: &SensitiveDataCipher,
) -> AppResult<Connection> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )?;
    run_migrations(&conn, cipher)?;
    if seed_demo {
        seed_if_empty(&conn, cipher)?;
    }
    Ok(conn)
}

fn ensure_column(conn: &Connection, table: &str, col: &str, def: &str) -> AppResult<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<_, _>>()?;
    if !cols.iter().any(|c| c == col) {
        conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {col} {def}"), [])?;
    }
    Ok(())
}

pub fn run_migrations(conn: &Connection, cipher: &SensitiveDataCipher) -> AppResult<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS conference_settings (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            title_zh TEXT NOT NULL,
            title_en TEXT NOT NULL,
            overview_zh TEXT NOT NULL,
            overview_en TEXT NOT NULL,
            guide_zh TEXT NOT NULL,
            guide_en TEXT NOT NULL,
            system_version TEXT NOT NULL DEFAULT '0.2.0',
            maintenance_notice TEXT NOT NULL DEFAULT '',
            round1_deadline TEXT NOT NULL,
            round2_deadline TEXT NOT NULL,
            payment_deadline TEXT NOT NULL,
            full_refund_deadline TEXT NOT NULL,
            half_refund_deadline TEXT NOT NULL,
            conference_start TEXT NOT NULL,
            conference_end TEXT NOT NULL,
            bank_card_no TEXT NOT NULL DEFAULT '',
            bank_name TEXT NOT NULL DEFAULT '',
            bank_holder TEXT NOT NULL DEFAULT '',
            alipay_qr_path TEXT NOT NULL DEFAULT '',
            alipay_email TEXT NOT NULL DEFAULT '',
            alipay_name TEXT NOT NULL DEFAULT '',
            cash_address TEXT NOT NULL DEFAULT '',
            cash_recipient TEXT NOT NULL DEFAULT '',
            cash_postal_code TEXT NOT NULL DEFAULT '',
            fee_normal REAL NOT NULL DEFAULT 300.0,
            fee_internal REAL NOT NULL DEFAULT 150.0,
            fee_leader REAL NOT NULL DEFAULT 300.0,
            fee_observer REAL NOT NULL DEFAULT 180.0,
            fee_faculty_advisor REAL NOT NULL DEFAULT 100.0,
            fee_hotel_per_night REAL NOT NULL DEFAULT 220.0
        );

        CREATE TABLE IF NOT EXISTS committees (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL UNIQUE,
            topic1 TEXT NOT NULL,
            topic2 TEXT NOT NULL DEFAULT '',
            delegation_count INTEGER NOT NULL DEFAULT 20,
            exec_type TEXT NOT NULL DEFAULT 'regular',
            delegate_mode TEXT NOT NULL DEFAULT 'single',
            delegates_per_delegation INTEGER NOT NULL DEFAULT 1,
            round2_type TEXT NOT NULL DEFAULT 'none',
            round1_prompt_path TEXT NOT NULL DEFAULT '',
            round2_prompt_path TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            email TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL,
            account_kind TEXT NOT NULL, -- 'delegate' | 'management'
            is_active INTEGER NOT NULL DEFAULT 1,
            email_verified INTEGER NOT NULL DEFAULT 0,
            verify_code TEXT,
            reset_code TEXT,
            reset_expires_at TEXT,
            mgmt_role TEXT,
            assigned_committee_id INTEGER REFERENCES committees(id) ON DELETE SET NULL,
            permissions_json TEXT,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS teams (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            public_email TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL,
            join_code TEXT NOT NULL UNIQUE,
            leader_user_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
            reset_code TEXT,
            reset_expires_at TEXT,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS seats (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            committee_id INTEGER NOT NULL REFERENCES committees(id) ON DELETE CASCADE,
            delegation_name TEXT NOT NULL,
            seat_label TEXT NOT NULL,
            role_type TEXT NOT NULL DEFAULT 'delegate',
            assigned_delegate_id INTEGER UNIQUE REFERENCES users(id) ON DELETE SET NULL,
            UNIQUE(committee_id, seat_label)
        );

        CREATE TABLE IF NOT EXISTS delegates (
            reg_no INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            gender TEXT NOT NULL,
            school TEXT NOT NULL,
            phone TEXT NOT NULL,
            id_card TEXT NOT NULL DEFAULT '',
            id_card_hash TEXT NOT NULL DEFAULT '',
            id_type TEXT NOT NULL DEFAULT 'china_id',
            pending_email TEXT,
            delegate_type TEXT NOT NULL DEFAULT 'normal', -- normal | internal | observer | faculty_advisor
            participation_mode TEXT NOT NULL DEFAULT 'individual', -- individual | team
            team_id INTEGER REFERENCES teams(id) ON DELETE SET NULL,
            first_choice_committee_id INTEGER REFERENCES committees(id) ON DELETE SET NULL,
            second_choice_committee_id INTEGER REFERENCES committees(id) ON DELETE SET NULL,
            student_id_photo TEXT NOT NULL DEFAULT '',
            student_no TEXT NOT NULL DEFAULT '',
            college TEXT NOT NULL DEFAULT '',
            enrollment_year TEXT NOT NULL DEFAULT '',
            internal_status TEXT NOT NULL DEFAULT 'none', -- none | pending | approved | declined
            work_card_photo TEXT NOT NULL DEFAULT '',
            fa_college TEXT NOT NULL DEFAULT '',
            employee_no TEXT NOT NULL DEFAULT '',
            fa_status TEXT NOT NULL DEFAULT 'none', -- none | pending | approved | declined
            round1_file_path TEXT NOT NULL DEFAULT '',
            round1_submitted_at TEXT,
            round1_review TEXT NOT NULL DEFAULT '',
            assigned_committee_id INTEGER REFERENCES committees(id) ON DELETE SET NULL,
            committee_assigned_at TEXT,
            round2_file_path TEXT NOT NULL DEFAULT '',
            round2_submitted_at TEXT,
            round2_review TEXT NOT NULL DEFAULT '',
            assigned_seat_id INTEGER UNIQUE REFERENCES seats(id) ON DELETE SET NULL,
            seat_assigned_at TEXT,
            is_dropped INTEGER NOT NULL DEFAULT 0,
            drop_requested INTEGER NOT NULL DEFAULT 0,
            drop_requested_at TEXT
        );

        CREATE TABLE IF NOT EXISTS interview_slots (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            delegate_user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            committee_id INTEGER NOT NULL REFERENCES committees(id) ON DELETE CASCADE,
            slot_index INTEGER NOT NULL,
            start_time TEXT NOT NULL,
            end_time TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'pending', -- pending | confirmed | rejected
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS special_services (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title_zh TEXT NOT NULL,
            title_en TEXT NOT NULL,
            fee REAL NOT NULL DEFAULT 0.0,
            description_zh TEXT NOT NULL DEFAULT '',
            description_en TEXT NOT NULL DEFAULT '',
            media_url TEXT NOT NULL DEFAULT '',
            is_active INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS orders (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            serial_no TEXT NOT NULL UNIQUE,
            payer_user_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
            team_id INTEGER REFERENCES teams(id) ON DELETE SET NULL,
            total_amount REAL NOT NULL DEFAULT 0.0,
            status TEXT NOT NULL DEFAULT 'pending', -- pending | paid | refund_requested | refunded
            verified_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
            verified_at TEXT,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS order_items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            order_id INTEGER NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
            delegate_user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            item_type TEXT NOT NULL, -- conference_fee | hotel | special_service
            service_id INTEGER REFERENCES special_services(id) ON DELETE SET NULL,
            nights INTEGER NOT NULL DEFAULT 0,
            amount REAL NOT NULL DEFAULT 0.0,
            status TEXT NOT NULL DEFAULT 'pending' -- pending | paid | refund_requested | refunded
        );

        CREATE TABLE IF NOT EXISTS special_service_enrollments (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            delegate_user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            service_id INTEGER NOT NULL REFERENCES special_services(id) ON DELETE CASCADE,
            status TEXT NOT NULL DEFAULT 'pending_payment', -- pending_payment | enrolled | drop_requested | dropped
            order_id INTEGER REFERENCES orders(id) ON DELETE SET NULL,
            created_at TEXT NOT NULL,
            UNIQUE(delegate_user_id, service_id)
        );

        CREATE TABLE IF NOT EXISTS refund_requests (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            refund_no TEXT NOT NULL UNIQUE,
            order_id INTEGER NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
            delegate_user_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
            team_id INTEGER REFERENCES teams(id) ON DELETE SET NULL,
            order_item_ids_json TEXT NOT NULL,
            original_amount REAL NOT NULL,
            refund_ratio REAL NOT NULL,
            refund_amount REAL NOT NULL,
            method TEXT NOT NULL, -- cash_onsite | alipay | bank
            alipay_account TEXT NOT NULL DEFAULT '',
            bank_name TEXT NOT NULL DEFAULT '',
            bank_account TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'pending', -- pending | completed
            processed_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
            processed_at TEXT,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS sessions (
            token TEXT PRIMARY KEY,
            principal_kind TEXT NOT NULL, -- user | team
            principal_id INTEGER NOT NULL,
            impersonated_by_user_id INTEGER REFERENCES users(id) ON DELETE SET NULL,
            created_at TEXT NOT NULL,
            expires_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS notifications (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            channel TEXT NOT NULL, -- email | sms
            recipient TEXT NOT NULL,
            subject TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL,
            provider_status TEXT NOT NULL DEFAULT 'simulated',
            scheduled_for TEXT,
            created_by TEXT NOT NULL DEFAULT 'system',
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS audit_logs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            actor_kind TEXT NOT NULL,
            actor_id INTEGER,
            actor_email TEXT NOT NULL,
            action TEXT NOT NULL,
            target TEXT NOT NULL,
            details TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_delegates_team ON delegates(team_id);
        CREATE INDEX IF NOT EXISTS idx_delegates_committee ON delegates(assigned_committee_id);
        CREATE INDEX IF NOT EXISTS idx_seats_committee ON seats(committee_id);
        CREATE INDEX IF NOT EXISTS idx_order_items_delegate ON order_items(delegate_user_id);
        CREATE INDEX IF NOT EXISTS idx_audit_created ON audit_logs(created_at DESC);
        ",
    )?;

    // Safe incremental column migrations for existing databases
    ensure_column(conn, "delegates", "id_card_hash", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "delegates", "id_type", "TEXT NOT NULL DEFAULT 'china_id'")?;
    ensure_column(conn, "conference_settings", "require_id_number", "INTEGER NOT NULL DEFAULT 1")?;
    ensure_column(conn, "conference_settings", "placard_template_path", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "conference_settings", "placard_keys_json", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "conference_settings", "badge_template_path", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "conference_settings", "badge_keys_json", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "committees", "placard_template_path", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "committees", "placard_keys_json", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "committees", "badge_template_path", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(conn, "committees", "badge_keys_json", "TEXT NOT NULL DEFAULT ''")?;

    // Migrate any legacy plaintext National IDs to AES-256-GCM + HMAC blind index
    {
        let mut stmt = conn.prepare("SELECT user_id, id_type, id_card, id_card_hash FROM delegates")?;
        let rows: Vec<(i64, String, String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        for (uid, id_type, raw_id, hash) in rows {
            if raw_id.trim().is_empty() || raw_id.starts_with("exempt:") {
                continue;
            }
            if !SensitiveDataCipher::is_encrypted(&raw_id) || hash.is_empty() {
                let plain = cipher.decrypt(&raw_id).unwrap_or(raw_id.clone());
                let enc = if SensitiveDataCipher::is_encrypted(&raw_id) {
                    raw_id
                } else {
                    cipher.encrypt(&plain)?
                };
                let bidx = cipher.blind_index(&id_type, &plain);
                conn.execute(
                    "UPDATE delegates SET id_card = ?1, id_card_hash = ?2 WHERE user_id = ?3",
                    params![enc, bidx, uid],
                )?;
            }
        }
    }
    if let Err(err) = conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_delegates_id_card_hash
         ON delegates(id_card_hash) WHERE id_card_hash != ''",
        [],
    ) {
        tracing::warn!("Could not create idx_delegates_id_card_hash: {err}");
    }

    // Sync upgraded role permission defaults safely on existing staff rows
    {
        let mut stmt = conn.prepare(
            "SELECT id, mgmt_role, permissions_json FROM users WHERE account_kind = 'management'",
        )?;
        let rows: Vec<(i64, Option<String>, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        for (uid, role_opt, perms_opt) in rows {
            let Some(role) = role_opt else { continue };
            let mut perms: Vec<String> = perms_opt
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_else(|| default_permissions_for_role(&role));
            let mut changed = false;
            if role == "dais" {
                for needed in ["view_delegates", "edit_delegates", "edit_committee"] {
                    if !perms.iter().any(|p| p == needed) {
                        perms.push(needed.to_string());
                        changed = true;
                    }
                }
                let before = perms.len();
                perms.retain(|p| p != "edit_conference");
                if perms.len() != before {
                    changed = true;
                }
            } else if role == "super_team" {
                for needed in ["edit_conference", "edit_committee"] {
                    if !perms.iter().any(|p| p == needed) {
                        perms.push(needed.to_string());
                        changed = true;
                    }
                }
            } else if role == "admin" {
                for needed in default_permissions_for_role("admin") {
                    if !perms.iter().any(|p| p == &needed) {
                        perms.push(needed);
                        changed = true;
                    }
                }
            }
            if changed {
                let json_str = serde_json::to_string(&perms).unwrap();
                let _ = conn.execute(
                    "UPDATE users SET permissions_json = ?1 WHERE id = ?2",
                    params![json_str, uid],
                );
            }
        }
    }

    // Enforce single active admission fee & special service at DB level (safe on existing DBs)
    if let Err(err) = conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_unique_active_conference_fee
         ON order_items(delegate_user_id)
         WHERE item_type = 'conference_fee' AND status != 'refunded'",
        [],
    ) {
        tracing::warn!("Could not create idx_unique_active_conference_fee (pre-existing duplicate rows?): {err}");
    }
    if let Err(err) = conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_unique_active_special_service
         ON order_items(delegate_user_id, service_id)
         WHERE item_type = 'special_service' AND status != 'refunded'",
        [],
    ) {
        tracing::warn!("Could not create idx_unique_active_special_service (pre-existing duplicate rows?): {err}");
    }
    Ok(())
}

pub fn generate_seats_for_delegations(
    conn: &Connection,
    committee_id: i64,
    exec_type: &str,
    delegate_mode: &str,
    delegates_per_delegation: i64,
    delegation_names: &[String],
) -> AppResult<usize> {
    let mut created = 0usize;
    let count_per = delegates_per_delegation.max(1);

    for raw_name in delegation_names {
        let name = raw_name.trim();
        if name.is_empty() {
            continue;
        }
        match exec_type {
            "mpc" => {
                // 1 Editor-in-Chief + N Journalists
                let chief_label = format!("{name} - 主编 / Editor-in-Chief");
                created += conn.execute(
                    "INSERT OR IGNORE INTO seats (committee_id, delegation_name, seat_label, role_type)
                     VALUES (?1, ?2, ?3, 'editor_in_chief')",
                    params![committee_id, name, chief_label],
                )?;
                for idx in 1..=count_per {
                    let label = format!("{name} - 记者 #{idx} / Journalist #{idx}");
                    created += conn.execute(
                        "INSERT OR IGNORE INTO seats (committee_id, delegation_name, seat_label, role_type)
                         VALUES (?1, ?2, ?3, 'journalist')",
                        params![committee_id, name, label],
                    )?;
                }
            }
            "crisis_linked" => {
                for idx in 1..=count_per {
                    let label = format!("{name} - 联动席位 #{idx} / Linked Seat #{idx}");
                    created += conn.execute(
                        "INSERT OR IGNORE INTO seats (committee_id, delegation_name, seat_label, role_type)
                         VALUES (?1, ?2, ?3, 'delegate')",
                        params![committee_id, name, label],
                    )?;
                }
            }
            _ => {
                let slots = match delegate_mode {
                    "single" => 1,
                    "double" => 2,
                    _ => count_per,
                };
                if slots == 1 {
                    created += conn.execute(
                        "INSERT OR IGNORE INTO seats (committee_id, delegation_name, seat_label, role_type)
                         VALUES (?1, ?2, ?3, 'delegate')",
                        params![committee_id, name, name],
                    )?;
                } else {
                    for idx in 1..=slots {
                        let label = format!("{name} - 代表 #{idx} / Delegate #{idx}");
                        created += conn.execute(
                            "INSERT OR IGNORE INTO seats (committee_id, delegation_name, seat_label, role_type)
                             VALUES (?1, ?2, ?3, 'delegate')",
                            params![committee_id, name, label],
                        )?;
                    }
                }
            }
        }
    }

    // Ensure every committee also has Observer seat option as required by SRS 3.3
    let obs_label = "观察员 / Observer";
    let _ = conn.execute(
        "INSERT OR IGNORE INTO seats (committee_id, delegation_name, seat_label, role_type)
         VALUES (?1, 'Observer', ?2, 'observer')",
        params![committee_id, obs_label],
    );

    Ok(created)
}

pub fn reset_conference_settings_to_exemplary(conn: &Connection) -> AppResult<()> {
    let now = Utc::now();
    let fmt = |d: Duration| (now + d).format("%Y-%m-%dT%H:%M").to_string();
    conn.execute("DELETE FROM conference_settings", [])?;
    conn.execute(
        "INSERT INTO conference_settings (
            id, title_zh, title_en, overview_zh, overview_en, guide_zh, guide_en,
            system_version, maintenance_notice,
            round1_deadline, round2_deadline, payment_deadline,
            full_refund_deadline, half_refund_deadline, conference_start, conference_end,
            bank_card_no, bank_name, bank_holder,
            alipay_qr_path, alipay_email, alipay_name,
            cash_address, cash_recipient, cash_postal_code,
            fee_normal, fee_internal, fee_leader, fee_observer, fee_faculty_advisor, fee_hotel_per_night,
            require_id_number
        ) VALUES (
            1, ?1, ?2, ?3, ?4, ?5, ?6,
            '0.3.0', '',
            ?7, ?8, ?9,
            ?10, ?11, ?12, ?13,
            '6228 0000 0000 0000 000 (示例银行卡号 / Example)', '示例开户银行 / Example Bank Branch', '示例收款户名 / Example Account Holder',
            '', 'finance@example-mun.org', '示例支付宝账户 / Example Alipay Account',
            '示例邮寄地址 / Example Campus Mailing Address', '代表服务部 / Delegate Services', '000000',
            300.0, 150.0, 300.0, 180.0, 100.0, 220.0,
            1
        )",
        params![
            "模拟联合国大会代表管理系统（示例配置）",
            "Model United Nations Conference (Exemplary Setup)",
            "【示例文本】欢迎参加本次模拟联合国大会。请管理员在「会议与费用配置」中替换为您大会的正式简介、日程时间节点与收款账户信息。",
            "[Exemplary Text] Welcome to this Model United Nations Conference. Administrators can replace this overview, schedule deadlines, and payment details in Conference Settings.",
            "【示例指引】1. 完成代表注册与邮箱验证；2. 校内代表与指导教师上传身份证明材料待审；3. 按时完成第一/二轮学术测试；4. 核对交易序列号并完成缴费。",
            "[Exemplary Guide] 1. Register and verify your email; 2. Internal delegates and faculty advisors upload identity proof; 3. Complete Round 1/2 academic tests; 4. Pay using your generated Transaction Serial Number.",
            fmt(Duration::days(14)),
            fmt(Duration::days(28)),
            fmt(Duration::days(35)),
            fmt(Duration::days(30)),
            fmt(Duration::days(40)),
            fmt(Duration::days(50)),
            fmt(Duration::days(53)),
        ],
    )?;
    Ok(())
}

fn seed_if_empty(conn: &Connection, cipher: &SensitiveDataCipher) -> AppResult<()> {
    let settings_count: i64 =
        conn.query_row("SELECT COUNT(*) FROM conference_settings", [], |r| r.get(0))?;
    if settings_count > 0 {
        return Ok(());
    }

    let now = Utc::now();
    let fmt = |d: Duration| (now + d).format("%Y-%m-%dT%H:%M").to_string();

    conn.execute(
        "INSERT INTO conference_settings (
            id, title_zh, title_en, overview_zh, overview_en, guide_zh, guide_en,
            system_version, maintenance_notice,
            round1_deadline, round2_deadline, payment_deadline,
            full_refund_deadline, half_refund_deadline, conference_start, conference_end,
            bank_card_no, bank_name, bank_holder,
            alipay_qr_path, alipay_email, alipay_name,
            cash_address, cash_recipient, cash_postal_code,
            fee_normal, fee_internal, fee_leader, fee_observer, fee_faculty_advisor, fee_hotel_per_night
        ) VALUES (
            1, ?1, ?2, ?3, ?4, ?5, ?6,
            '0.2.0', '',
            ?7, ?8, ?9,
            ?10, ?11, ?12, ?13,
            '6228 4800 1234 5678 901', '中国农业银行浙江大学紫金港支行', '浙江大学模拟联合国协会',
            '', 'finance@zjumun.org', '浙大模联会务财务组',
            '浙江省杭州市西湖区余杭塘路866号浙江大学紫金港校区', '浙大模联代表服务部', '310058',
            360.0, 180.0, 360.0, 200.0, 120.0, 240.0
        )",
        params![
            "浙江大学模拟联合国大会代表管理系统",
            "ZJUMUN Delegate Management System",
            "欢迎参加浙江大学模拟联合国大会！本系统面向全体代表、领队、观察员、指导教师及会务与学术团队，提供一站式注册、两轮学术测试、委员会与席位分配、缴费退费及特殊服务报名。",
            "Welcome to the Zhejiang University Model United Nations Conference! This platform serves delegates, team leaders, observers, faculty advisors, and organizing committees for registration, two-round academic testing, committee/seat allocation, payments, refunds, and special services.",
            "1. 完成注册并验证邮箱；2. 校内代表与指导教师上传证件待审核；3. 下载并提交第一轮学术测试；4. 获得委员会分配后完成第二轮笔试或预约面试；5. 生成缴费订单并备注交易序列号完成汇款；6. 领队可在团队面板统一管理成员订单与特殊服务。",
            "1. Register and verify your email; 2. Internal delegates & faculty advisors upload ID for review; 3. Download and submit Round 1 academic test; 4. After committee assignment, complete Round 2 written test or book an interview; 5. Generate payment order and include the transaction serial number in transfer memo; 6. Team leaders can manage batch orders and special services from the Team Portal.",
            fmt(Duration::days(14)),
            fmt(Duration::days(28)),
            fmt(Duration::days(35)),
            fmt(Duration::days(30)),
            fmt(Duration::days(40)),
            fmt(Duration::days(50)),
            fmt(Duration::days(53)),
        ],
    )?;

    // Seed 4 Committees showcasing all 4 execution types and all 3 Round 2 modes
    let created_at = now.to_rfc3339();
    let committees = vec![
        (
            "联合国安全理事会 (UNSC)",
            "地区冲突预防与维和行动改革",
            "人工智能军事化治理框架",
            15,
            "regular",
            "single",
            1,
            "interview",
            vec!["中国", "美国", "英国", "法国", "俄罗斯", "日本", "巴西", "德国", "印度", "南非"],
        ),
        (
            "联合国大会第一委员会 (DISEC)",
            "外层空间非武器化与国际合作",
            "自主武器系统的国际法约束",
            30,
            "regular",
            "double",
            2,
            "written",
            vec!["中国", "美国", "新加坡", "瑞士", "加拿大", "澳大利亚", "韩国", "瑞典"],
        ),
        (
            "历史联动危机委员会 (JCC 1962)",
            "古巴导弹危机多边联动处置",
            "",
            12,
            "crisis_linked",
            "crisis_linked",
            2,
            "interview",
            vec!["美方内阁", "苏方内阁", "古巴代表团", "联合国斡旋组"],
        ),
        (
            "主新闻中心 (MPC)",
            "大会全程多语种深度报道与舆论引导",
            "",
            8,
            "mpc",
            "mpc",
            2,
            "none",
            vec!["新华社", "路透社", "半岛电视台", "法新社"],
        ),
    ];

    let mut committee_ids = Vec::new();
    for (name, t1, t2, dcount, etype, dmode, per_del, r2type, delegations) in committees {
        conn.execute(
            "INSERT INTO committees (name, topic1, topic2, delegation_count, exec_type, delegate_mode, delegates_per_delegation, round2_type, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![name, t1, t2, dcount, etype, dmode, per_del, r2type, created_at],
        )?;
        let cid = conn.last_insert_rowid();
        committee_ids.push(cid);
        let del_strings: Vec<String> = delegations.into_iter().map(String::from).collect();
        generate_seats_for_delegations(conn, cid, etype, dmode, per_del, &del_strings)?;
    }

    // Seed Special Services
    conn.execute(
        "INSERT INTO special_services (title_zh, title_en, fee, description_zh, description_en, media_url, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            "杭州西湖文化城市观光",
            "Hangzhou West Lake Cultural Tour",
            120.0,
            "会后半日西湖精华游览，包含专车接送、双语导览与茶歇体验。",
            "Half-day post-conference West Lake tour including shuttle bus, bilingual guide, and Longjing tea break.",
            "",
            created_at
        ],
    )?;
    conn.execute(
        "INSERT INTO special_services (title_zh, title_en, fee, description_zh, description_en, media_url, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            "浙大模联十周年外交舞会",
            "ZJUMUN 10th Anniversary Diplomatic Social",
            80.0,
            "正式晚宴与外交社交夜，欢迎各位代表身着正装出席。",
            "Formal evening banquet and diplomatic social night. Business/formal attire recommended.",
            "",
            created_at
        ],
    )?;

    // Seed Management Accounts (one for each role in SRS SE-1)
    let default_pw_hash = hash_password("Admin123!")?;
    let staff = vec![
        ("admin@zjumun.org", "admin", None),
        ("super@zjumun.org", "super_team", None),
        ("control@zjumun.org", "delegate_control", None),
        ("finance@zjumun.org", "finance", None),
        ("academic@zjumun.org", "academic", None),
        ("dais.unsc@zjumun.org", "dais", Some(committee_ids[0])),
    ];
    for (email, role, cid) in staff {
        let perms = serde_json::to_string(&default_permissions_for_role(role)).unwrap();
        conn.execute(
            "INSERT INTO users (email, password_hash, account_kind, is_active, email_verified, mgmt_role, assigned_committee_id, permissions_json, created_at)
             VALUES (?1, ?2, 'management', 1, 1, ?3, ?4, ?5, ?6)",
            params![email, default_pw_hash, role, cid, perms, created_at],
        )?;
    }

    // Seed Demo Team + Demo Delegates
    let demo_pw = hash_password("Delegate123!")?;
    conn.execute(
        "INSERT INTO teams (name, public_email, password_hash, join_code, created_at)
         VALUES ('浙江大学代表团', 'team.zju@zjumun.org', ?1, '8826', ?2)",
        params![demo_pw, created_at],
    )?;
    let team_id = conn.last_insert_rowid();

    // Delegate 1: Team Leader + Internal Delegate (pending review)
    conn.execute(
        "INSERT INTO users (email, password_hash, account_kind, is_active, email_verified, created_at)
         VALUES ('lin.wei@zju.edu.cn', ?1, 'delegate', 1, 1, ?2)",
        params![demo_pw, created_at],
    )?;
    let d1_uid = conn.last_insert_rowid();
    let d1_id_enc = cipher.encrypt("330106200405120024")?;
    let d1_id_hash = cipher.blind_index("china_id", "330106200405120024");
    conn.execute(
        "INSERT INTO delegates (
            user_id, name, gender, school, phone, id_card, id_card_hash, id_type, delegate_type, participation_mode,
            team_id, first_choice_committee_id, second_choice_committee_id,
            student_no, college, enrollment_year, internal_status
        ) VALUES (?1, '林微', '女', '浙江大学', '13800138001', ?2, ?3, 'china_id', 'internal', 'team',
                  ?4, ?5, ?6, '3220101234', '公共管理学院', '2022', 'pending')",
        params![d1_uid, d1_id_enc, d1_id_hash, team_id, committee_ids[0], committee_ids[1]],
    )?;
    conn.execute(
        "UPDATE teams SET leader_user_id = ?1 WHERE id = ?2",
        params![d1_uid, team_id],
    )?;

    // Delegate 2: Normal delegate assigned to UNSC (ready for Round 2 interview)
    conn.execute(
        "INSERT INTO users (email, password_hash, account_kind, is_active, email_verified, created_at)
         VALUES ('chen.yu@fudan.edu.cn', ?1, 'delegate', 1, 1, ?2)",
        params![demo_pw, created_at],
    )?;
    let d2_uid = conn.last_insert_rowid();
    let d2_id_enc = cipher.encrypt("310110200308190013")?;
    let d2_id_hash = cipher.blind_index("china_id", "310110200308190013");
    conn.execute(
        "INSERT INTO delegates (
            user_id, name, gender, school, phone, id_card, id_card_hash, id_type, delegate_type, participation_mode,
            first_choice_committee_id, second_choice_committee_id,
            assigned_committee_id, committee_assigned_at, round1_review
        ) VALUES (?1, '陈宇', '男', '复旦大学', '13800138002', ?2, ?3, 'china_id', 'normal', 'individual',
                  ?4, ?5, ?4, ?6, '一轮立论扎实，逻辑清晰，建议分配至安理会。')",
        params![d2_uid, d2_id_enc, d2_id_hash, committee_ids[0], committee_ids[2], created_at],
    )?;

    // Delegate 3: Faculty Advisor (pending review)
    conn.execute(
        "INSERT INTO users (email, password_hash, account_kind, is_active, email_verified, created_at)
         VALUES ('prof.wang@zju.edu.cn', ?1, 'delegate', 1, 1, ?2)",
        params![demo_pw, created_at],
    )?;
    let d3_uid = conn.last_insert_rowid();
    let d3_id_enc = cipher.encrypt("330106198203150014")?;
    let d3_id_hash = cipher.blind_index("china_id", "330106198203150014");
    conn.execute(
        "INSERT INTO delegates (
            user_id, name, gender, school, phone, id_card, id_card_hash, id_type, delegate_type, participation_mode,
            team_id, fa_college, employee_no, fa_status
        ) VALUES (?1, '王致远', '男', '浙江大学', '13800138003', ?2, ?3, 'china_id', 'faculty_advisor', 'team',
                  ?4, '外国语学院', 'T2010089', 'pending')",
        params![d3_uid, d3_id_enc, d3_id_hash, team_id],
    )?;

    Ok(())
}
