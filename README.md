# MUN Delegate Management System (浙大模联代表管理系统)

[![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red.svg)](LICENSE)

A full-stack, database-backed **Model United Nations Delegate Management System** built with **Rust (Axum)** and **SQLite**, featuring a responsive mobile & desktop web UI with an extensible bilingual i18n architecture (`zh-CN` / `en-US`, ready for additional locales).

Implemented against the **浙大模联代表管理系统 需求文档 ver 0.2** specification.

---

## Key Features

### 1. Multi-Role Registration, Auth & Granular RBAC
- **Delegate Registration**: Regular delegates, internal student delegates (student ID photo upload, student ID, college, enrollment year), observers, and faculty advisors (work card upload, college, employee ID); live school autocomplete; 4-digit team join code; email verification & password reset.
- **Management & Academic Roles (SE-1)**:
  - `dais` (委员会主席团 — scoped to assigned committee)
  - `academic` (总学术团队)
  - `finance` (财务团队)
  - `delegate_control` (代表控制团队)
  - `super_team` (最高权限团队)
  - `admin` (管理员)
  - Every capability is stored as an individual permission that admins can customize per account.
- **Security, Privacy & Reliability**:
  - Passwords hashed with **Argon2** (`SE-2`), plus sliding-window brute-force rate limiting on login & password reset endpoints and hardened security response headers (`X-Content-Type-Options`, `X-Frame-Options: SAMEORIGIN`, `Referrer-Policy`, `Cache-Control: no-store` on `/api/*`).
  - **National ID / Passport Protection**: Encrypted at rest with **AES-256-GCM** using a separate key (`ID_CARD_ENCRYPTION_KEY` or `data/.id_key`, excluded from DB backups) paired with a keyed **HMAC-SHA256 blind index** for duplicate detection without storing plaintext IDs. Masked everywhere by default; only `delegate_control`, `super_team`, and `admin` can perform audited on-demand reveal (`Security.RevealIdCard`).
  - **International ID Flexibility**: Supports Chinese National ID (with automatic GB 11643-1999 18-digit checksum & birth-date validation), Passport, Other ID, and a conference-wide `require_id_number` toggle to disable ID collection when lodging doesn't require it.
  - Unique DB constraints prevent duplicate IDs (`IN-2`), duplicate seats (`IN-1`), and duplicate active admission fee / special event orders, with transactional seat allocation (`RO-1`).
  - Admin accounts are protected against deletion/deactivation; admins can batch-deactivate non-admin accounts or reset the entire system to a fresh exemplary state leaving only the admin account.
  - Immutable **Audit Log** (`SE-3`) recording actor, action, target, and timestamp.
  - 5 MB single-file upload guard (`PE-4`) for delegate files (25 MB for Photoshop `.psd` templates).

### 2. Academic Testing, Split-Screen Paper Grading & Allocation
- **Split-Screen Paper Grading Workbench**: Dais and Academic staff view each delegate's submitted Round 1 / Round 2 documents inline (embedded PDF, image, or text viewer) right beside the evaluation and committee/seat allocation panel, with a **"Save & Next Delegate"** flow.
- **Committee Dais Autonomy**: Dais members can view/edit delegates (without exposing National IDs), edit their own committee's details & prompts, and add or remove seats/positions — while Conference Basic Information stays restricted strictly to Super Team and Admin.
- **Round 1 & Round 2**: Supports written test, 15-minute interview booking (up to 3 slots), and direct seat allocation, plus Observer seat auto-conversion.

### 3. Conference Print Studio (Placards, Badges) & CSV Exports
- **Built-in Default Photoshop (`.psd`) Templates**: Downloadable B4 landscape horizontally folded double-sided placard `.psd` (top half rotated 180° so both sides stand upright when folded) and 90×130mm lanyard badge `.psd`, complete with named key layers (`{{COUNTRY}}`, `{{COMMITTEE}}`, `{{CONFERENCE}}`, `{{COUNTRY_BACK}}`, `{{COMMITTEE_BACK}}`, `{{NAME}}`, `{{SEAT}}`, `{{SCHOOL}}`, `{{ROLE}}`, `{{REG_NO}}`).
- **Custom Photoshop `.psd` Upload**: Upload customized `.psd` (or `.png`/`.jpg`) templates per conference or per committee; layer coordinates are auto-detected from matching key names.
- **Batch Print Generation**: Generate all conference or committee placards & badges as print-ready multi-page **PDF** (exact physical B4 / badge dimensions) or **PNG ZIP** archive, with live PNG preview.
- **Conference CSV Exports**: Download UTF-8 BOM `delegates.csv` and `countries.csv` (with `voting_rights` column for external speaking-order and voting systems).

### 3. Payments, Refunds & Special Services
- Itemized payment orders: Conference Fee (auto-priced by delegate type), Hotel Accommodation (per-night rate), and Special Services (auto-enrolls upon payment confirmation).
- Unique **Transaction Serial Number** generated from payment type, delegate/team number, timestamp, and delegate type, accompanied by Alipay QR/account, bank transfer, and cash-mail details.
- Automated **Refund Policy Engine**: 100% refund before full-refund cutoff, 50% refund before half-refund cutoff, blocked after cutoff; supports Alipay, Bank transfer, and On-site Cash (restricted to special services); dispatches Finance SMS alert.

### 4. Team / Delegation Leader Portal
- Team registration with public email, management password, and exclusive 4-digit join code.
- First-login mandatory Team Leader designation.
- Search and multi-select add/remove members (prompts & deletes team if all members removed), transfer leadership (dissolves team if no other members remain), edit team info (notifies Organizing Committee on name/email changes).
- Batch team payment orders, batch refunds, batch conference drop requests, and batch special-service exit requests.

### 5. Administration, Excel I/O, 253 SMS & Disaster Backup
- Conference setup: bilingual titles/overviews/guides, exact-to-the-minute deadlines, default fee schedule, Alipay QR upload, bank & cash info.
- Committees CRUD covering **Regular, Special, Linked Crisis (`crisis_linked`), and Main Press Center (`mpc`)** with **Excel/CSV delegation roster import** and automatic seat generation.
- Excel `.xlsx` export for active delegates, academic lists, and special service rosters; Excel/CSV batch staff account import.
- **253 SMS Gateway** integration (`SMS_253_ACCOUNT` / `SMS_253_PASSWORD`) with templates, committee scoping, scheduled reminders, and outbox logging.
- Standalone hidden **Force-Login** route (`/admin/force-login`) with impersonation banner & one-click return to admin session.
- One-click atomic SQLite backup download (`VACUUM INTO`) and daily backup scripts (`scripts/backup.sh`, `scripts/backup.ps1`).

---

## Quick Start (Local)

### Prerequisites
- Rust toolchain (`cargo` & `rustc`)

### Run Locally
```bash
cp .env.example .env
cargo run
```
Open **http://localhost:8080** in your browser (desktop or mobile).

### Seeded Demo Accounts (`SEED_DEMO_DATA=true`)
| Portal | Email | Password | Role |
|---|---|---|---|
| Management / Admin | `admin@zjumun.org` | `Admin123!` | Administrator (all permissions) |
| Management | `super@zjumun.org` | `Admin123!` | Super Team (includes Force-Login) |
| Management | `control@zjumun.org` | `Admin123!` | Delegate Control |
| Management | `finance@zjumun.org` | `Admin123!` | Finance Team |
| Management | `academic@zjumun.org` | `Admin123!` | General Academic Team |
| Management | `dais.unsc@zjumun.org` | `Admin123!` | UNSC Committee Dais |
| Delegate (Leader) | `lin.wei@zju.edu.cn` | `Delegate123!` | Internal Delegate & ZJU Team Leader |
| Delegate | `chen.yu@fudan.edu.cn` | `Delegate123!` | Regular Delegate (UNSC Round 2 Interview) |
| Team | `team.zju@zjumun.org` | `Delegate123!` | Zhejiang University Delegation (Join Code `8826`) |

---

## Deploying to an Online Web Server

### Option 1: Docker Compose (Recommended)
```bash
docker compose up -d --build
```
To enable HTTPS (TLS 1.2/1.3) via Nginx:
1. Place your TLS certificate and private key in `deploy/certs/fullchain.pem` and `deploy/certs/privkey.pem`.
2. Uncomment the `nginx` service block in `docker-compose.yml`.
3. Run `docker compose up -d`.

### Option 2: Cloud Platforms (Fly.io, Render, Railway, VPS)
The included `Dockerfile` builds a compact, self-contained Linux binary serving on `0.0.0.0:8080` with persistent volumes at `/app/data` (SQLite database) and `/app/uploads` (uploaded files).

---

## Extending Internationalization (i18n)

UI translations live under `static/locales/`:
1. Copy `static/locales/en-US.json` to `static/locales/<your-locale>.json` (for example `ja-JP.json` or `fr-FR.json`) and translate the strings.
2. Add an entry `{ "code": "ja-JP", "label": "日本語", "dir": "ltr" }` to `static/locales/manifest.json`.
3. The language selector in the navigation bar automatically discovers and loads the new locale with zero code changes.

---

## Running Tests

```bash
cargo test
```

---

## License

Licensed under the [MIT + NO CLAUDE License (`MITNC-1.0`)](LICENSE) (`LicenseRef-MITNC-1.0`, source-available) — MIT-style permissions for all non-excluded parties; excludes Anthropic, PBC and its Affiliates, with text-and-data-mining rights reserved.
